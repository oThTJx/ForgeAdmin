use forge_kernel::lifecycle::{
    ApplicationState, ResourceJournal, ShutdownCoordinator, ShutdownReport,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[test]
fn state_machine_happy_path() {
    let mut s = ApplicationState::Created;
    s = s.transition(ApplicationState::Building).unwrap();
    s = s.transition(ApplicationState::Built).unwrap();
    s = s.transition(ApplicationState::Starting).unwrap();
    s = s.transition(ApplicationState::Running).unwrap();
    s = s.transition(ApplicationState::Stopping).unwrap();
    s = s.transition(ApplicationState::Stopped).unwrap();
    assert_eq!(s, ApplicationState::Stopped);
}

#[test]
fn invalid_transition_rejected() {
    let s = ApplicationState::Created;
    assert!(s.transition(ApplicationState::Running).is_err());
}

#[tokio::test]
async fn journal_releases_reverse_order() {
    let order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut j = ResourceJournal::new();
    for name in ["a", "b", "c"] {
        let order = order.clone();
        let n = name.to_string();
        j.register(name, move || {
            let order = order.clone();
            let n = n.clone();
            async move {
                order.lock().unwrap().push(n);
                Ok(())
            }
        });
    }
    let (released, errs) = j.release_all().await;
    assert_eq!(released, 3);
    assert!(errs.is_empty());
    assert_eq!(
        &*order.lock().unwrap(),
        &["c".to_string(), "b".to_string(), "a".to_string()]
    );
}

#[tokio::test]
async fn shutdown_coordinator_runs_once() {
    let coord = Arc::new(ShutdownCoordinator::new());
    let hits = Arc::new(AtomicUsize::new(0));

    let mut set = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let coord = coord.clone();
        let hits = hits.clone();
        set.spawn(async move {
            coord
                .run_once(|_| {
                    let hits = hits.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        Ok(ShutdownReport::default())
                    }
                })
                .await
                .unwrap()
        });
    }
    while set.join_next().await.is_some() {}
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
