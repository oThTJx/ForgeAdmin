//! Runtime registry semantics: eager construction, stable identity, shutdown.

use forge_kernel::di::{ContainerBuilder, DiError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Default)]
struct Counter {
    hits: AtomicUsize,
}

impl Counter {
    fn bump(&self) -> usize {
        self.hits.fetch_add(1, Ordering::SeqCst) + 1
    }
}

#[test]
fn singleton_identity_is_stable_without_lazy_resolution() {
    let created = Arc::new(AtomicUsize::new(0));
    let created_for_factory = created.clone();
    let mut builder = ContainerBuilder::new();
    builder
        .singleton::<Counter>(move || {
            created_for_factory.fetch_add(1, Ordering::SeqCst);
            Ok(Counter::default())
        })
        .unwrap();
    assert_eq!(created.load(Ordering::SeqCst), 1);

    let container = builder.build().unwrap();
    let first = container.resolve::<Counter>().unwrap();
    let second = container.resolve::<Counter>().unwrap();

    assert!(Arc::ptr_eq(&first, &second));
    first.bump();
    assert_eq!(second.hits.load(Ordering::SeqCst), 1);
    assert_eq!(created.load(Ordering::SeqCst), 1);
}

#[test]
fn shutdown_rejects_new_resolves() {
    let mut builder = ContainerBuilder::new();
    builder
        .singleton::<Counter>(|| Ok(Counter::default()))
        .unwrap();
    let container = builder.build().unwrap();
    container.shut_down();

    assert!(matches!(
        container.resolve::<Counter>(),
        Err(DiError::ShutDown)
    ));
}
