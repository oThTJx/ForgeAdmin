//! KERNEL-MVP #7 / #10   scope close idempotent; child close leaves parent usable.

use forge_kernel::di::ContainerBuilder;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Token {
    #[allow(dead_code)]
    id: u64,
}

#[tokio::test]
async fn close_is_idempotent() {
    let mut b = ContainerBuilder::new();
    b.scoped::<Token>(|| Ok(Token { id: 1 })).unwrap();
    let c = b.build().unwrap();
    let scope = c.create_scope().unwrap();
    let _ = c.resolve_in::<Token>(&scope).await.unwrap();
    scope.close();
    scope.close();
    assert!(scope.is_closed());
    assert!(c.resolve_in::<Token>(&scope).await.is_err());
}

#[tokio::test]
async fn child_close_does_not_release_parent() {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let mut b = ContainerBuilder::new();
    b.scoped::<Token>(|| {
        Ok(Token {
            id: NEXT.fetch_add(1, Ordering::SeqCst) as u64,
        })
    })
    .unwrap();
    let c = b.build().unwrap();
    let parent = c.create_scope().unwrap();
    let child = c.create_child_scope(&parent).unwrap();

    let p1 = c.resolve_in::<Token>(&parent).await.unwrap();
    let c1 = c.resolve_in::<Token>(&child).await.unwrap();
    assert!(!Arc::ptr_eq(&p1, &c1));

    child.close();
    assert!(c.resolve_in::<Token>(&child).await.is_err());
    let p2 = c.resolve_in::<Token>(&parent).await.unwrap();
    assert!(Arc::ptr_eq(&p1, &p2));
    assert!(child.parent_alive());
}
