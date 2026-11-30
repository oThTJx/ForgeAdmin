//! Prototype C: dependency graph   cycles, missing deps, singleton scoped.

use forge_kernel::di::{ContainerBuilder, DiError};

struct ServiceA;
struct ServiceB;
struct ServiceC;
struct ScopedCtx;
struct TransientMid;
struct SingletonTop;

fn expect_err(result: Result<forge_kernel::di::Container, DiError>) -> DiError {
    match result {
        Err(e) => e,
        Ok(_) => panic!("expected build error"),
    }
}

#[tokio::test]
async fn circular_dependency_fails_at_build() {
    let mut b = ContainerBuilder::new();
    b.singleton::<ServiceA>(|| Ok(ServiceA)).unwrap();
    b.singleton::<ServiceB>(|| Ok(ServiceB)).unwrap();
    b.depend::<ServiceA, ServiceB>().unwrap();
    b.depend::<ServiceB, ServiceA>().unwrap();
    let err = expect_err(b.build());
    assert!(matches!(err, DiError::CircularDependency { .. }));
}

#[tokio::test]
async fn missing_dependency_fails_at_build() {
    let mut b = ContainerBuilder::new();
    b.singleton::<ServiceA>(|| Ok(ServiceA)).unwrap();
    b.depend::<ServiceA, ServiceC>().unwrap();
    let err = expect_err(b.build());
    assert!(matches!(err, DiError::MissingDependency { .. }));
}

#[tokio::test]
async fn singleton_direct_scoped_dependency_rejected() {
    let mut b = ContainerBuilder::new();
    b.singleton::<SingletonTop>(|| Ok(SingletonTop)).unwrap();
    b.scoped::<ScopedCtx>(|| Ok(ScopedCtx)).unwrap();
    b.depend::<SingletonTop, ScopedCtx>().unwrap();
    let err = expect_err(b.build());
    assert!(matches!(err, DiError::LifetimeViolation { .. }));
}

#[tokio::test]
async fn singleton_transitive_scoped_via_transient_rejected() {
    let mut b = ContainerBuilder::new();
    b.singleton::<SingletonTop>(|| Ok(SingletonTop)).unwrap();
    b.transient::<TransientMid>(|| Ok(TransientMid)).unwrap();
    b.scoped::<ScopedCtx>(|| Ok(ScopedCtx)).unwrap();
    b.depend::<SingletonTop, TransientMid>().unwrap();
    b.depend::<TransientMid, ScopedCtx>().unwrap();
    let err = expect_err(b.build());
    assert!(matches!(err, DiError::LifetimeViolation { .. }));
}

#[tokio::test]
async fn valid_graph_builds() {
    let mut b = ContainerBuilder::new();
    b.singleton::<ServiceA>(|| Ok(ServiceA)).unwrap();
    b.singleton::<ServiceB>(|| Ok(ServiceB)).unwrap();
    b.scoped::<ScopedCtx>(|| Ok(ScopedCtx)).unwrap();
    b.depend::<ServiceA, ServiceB>().unwrap();
    b.depend::<ScopedCtx, ServiceA>().unwrap();
    assert!(b.build().is_ok());
}
