//! KERNEL-MVP #6   factory failure is observable; waiters do not hang forever.

use forge_kernel::di::{ContainerBuilder, DiError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::task::JoinSet;

struct Boom;

#[tokio::test]
async fn concurrent_failed_init_all_observe_error() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_c = attempts.clone();
    let mut b = ContainerBuilder::new();
    b.singleton::<Boom>(move || {
        attempts_c.fetch_add(1, Ordering::SeqCst);
        Err(DiError::Factory {
            service: forge_kernel::di::ServiceKey::of::<Boom>(),
            message: "boom".into(),
        })
    })
    .unwrap();
    let c = b.build().unwrap();

    let mut set = JoinSet::new();
    for _ in 0..50 {
        let c = c.clone();
        set.spawn(async move { c.resolve::<Boom>().await });
    }
    let mut errors = 0;
    while let Some(joined) = set.join_next().await {
        assert!(joined.unwrap().is_err());
        errors += 1;
    }
    assert_eq!(errors, 50);
    // OnceCell retries after failure   at least one attempt, may be more; must be finite.
    assert!(attempts.load(Ordering::SeqCst) >= 1);
    assert!(attempts.load(Ordering::SeqCst) <= 50);
}
