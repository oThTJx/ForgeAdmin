use forge_kernel::core::Cancellation;

#[tokio::test]
async fn child_sees_parent_cancel() {
    let parent = Cancellation::new();
    let child = parent.child();
    let grand = child.child();
    assert!(!grand.is_cancelled());
    parent.cancel();
    assert!(child.is_cancelled());
    assert!(grand.is_cancelled());
}

#[tokio::test]
async fn child_cancel_does_not_cancel_parent() {
    let parent = Cancellation::new();
    let child = parent.child();
    child.cancel();
    assert!(child.is_cancelled());
    assert!(!parent.is_cancelled());
}
