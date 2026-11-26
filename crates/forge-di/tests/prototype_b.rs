//! Prototype B: singleton single-flight, scoped isolation, cancel, shutdown.

use forge_di::ContainerBuilder;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::task::JoinSet;

#[derive(Default)]
struct Counter {
    hits: AtomicUsize,
}

impl Counter {
    fn bump(&self) -> usize {
        self.hits.fetch_add(1, Ordering::SeqCst) + 1
    }
}

struct RequestCtx {
    id: u64,
}

#[tokio::test]
async fn singleton_concurrent_resolve_initializes_once() {
    let created = Arc::new(AtomicUsize::new(0));
    let created_c = created.clone();

    let mut b = ContainerBuilder::new();
    b.singleton::<Counter>(move || {
        created_c.fetch_add(1, Ordering::SeqCst);
        Ok(Counter::default())
    })
    .unwrap();
    let c = b.build().unwrap();

    let mut set = JoinSet::new();
    for _ in 0..100 {
        let c = c.clone();
        set.spawn(async move {
            let counter = c.resolve::<Counter>().await.unwrap();
            counter.bump();
        });
    }
    while set.join_next().await.is_some() {}

    assert_eq!(created.load(Ordering::SeqCst), 1);
    let counter = c.resolve::<Counter>().await.unwrap();
    assert_eq!(counter.hits.load(Ordering::SeqCst), 100);
}

#[tokio::test]
async fn scoped_instances_are_isolated_across_scopes() {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let mut b = ContainerBuilder::new();
    b.scoped::<RequestCtx>(|| {
        Ok(RequestCtx {
            id: NEXT.fetch_add(1, Ordering::SeqCst) as u64,
        })
    })
    .unwrap();
    let c = b.build().unwrap();

    let a = c.create_scope().unwrap();
    let b_scope = c.create_scope().unwrap();

    let a1 = c.resolve_in::<RequestCtx>(&a).await.unwrap();
    let a2 = c.resolve_in::<RequestCtx>(&a).await.unwrap();
    let b1 = c.resolve_in::<RequestCtx>(&b_scope).await.unwrap();

    assert!(Arc::ptr_eq(&a1, &a2));
    assert!(!Arc::ptr_eq(&a1, &b1));
    assert_ne!(a1.id, b1.id);

    a.close();
    assert!(c.resolve_in::<RequestCtx>(&a).await.is_err());
}

#[tokio::test]
async fn request_cancel_does_not_break_singleton_init() {
    let created = Arc::new(AtomicUsize::new(0));
    let created_c = created.clone();

    let mut b = ContainerBuilder::new();
    b.singleton::<Counter>(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        created_c.fetch_add(1, Ordering::SeqCst);
        Ok(Counter::default())
    })
    .unwrap();
    let c = b.build().unwrap();

    let c1 = c.clone();
    let cancelled = tokio::spawn(async move {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(5),
            c1.resolve::<Counter>(),
        )
        .await;
    });

    let c2 = c.clone();
    let ok = tokio::spawn(async move { c2.resolve::<Counter>().await.unwrap() });

    let _ = cancelled.await;
    let counter = ok.await.unwrap();
    assert_eq!(created.load(Ordering::SeqCst), 1);
    assert_eq!(counter.bump(), 1);
}

#[tokio::test]
async fn shutdown_rejects_new_scopes_and_resolves() {
    let mut b = ContainerBuilder::new();
    b.singleton::<Counter>(|| Ok(Counter::default())).unwrap();
    let c = b.build().unwrap();
    c.shut_down();
    assert!(c.create_scope().is_err());
    assert!(c.resolve::<Counter>().await.is_err());
}
