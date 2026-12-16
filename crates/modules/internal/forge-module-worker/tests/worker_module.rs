use forge_assembly::ContributedModule;
use forge_kernel::module::Module;
use forge_module_worker::{WorkerModule, ECHO_JOB_NAME, MODULE_ID};

#[test]
fn descriptor_is_canonical_and_provides_worker_seam() {
    let descriptor = WorkerModule.descriptor();
    assert_eq!(descriptor.id.0, MODULE_ID);
    assert_eq!(descriptor.provides, vec!["jobs.worker"]);
}

#[tokio::test]
async fn app_contributes_demo_job_handler() {
    let jobs = WorkerModule.contribute().expect("job contribution").jobs;
    assert!(jobs
        .entries
        .iter()
        .any(|entry| entry.definition.name == ECHO_JOB_NAME));
}
