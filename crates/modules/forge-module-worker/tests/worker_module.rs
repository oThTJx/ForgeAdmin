use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{Module, ModuleAppBuilder};
use forge_module_worker::{WorkerModule, ECHO_JOB_NAME, MODULE_ID};

#[test]
fn descriptor_is_canonical_and_provides_worker_seam() {
    let descriptor = WorkerModule.descriptor();
    assert_eq!(descriptor.id.0, MODULE_ID);
    assert_eq!(descriptor.provides, vec!["jobs.worker"]);
}

#[tokio::test]
async fn app_contributes_demo_job_handler() {
    let mut app = ModuleAppBuilder::new()
        .module(WorkerModule)
        .build()
        .unwrap();
    app.start().await.unwrap();
    let jobs = app
        .contributions_mut()
        .take::<JobHandlerContribution>()
        .expect("job handler contribution");
    assert!(jobs
        .entries
        .iter()
        .any(|entry| entry.definition.name == ECHO_JOB_NAME));
}
